//! The receipt of the band toolbar, a recorded list over the reader page.
use super::{
    direct::{deliver, handles, Replay},
    open_dialog,
    render::{actions::DetachedRows, xp_epub_page_actions},
    EpubSession, Prepare, Raw,
};
use crate::app::scene::list::Use;
use core::{
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_ui::scene::{Command, Kind};

#[repr(C)]
#[derive(Clone, Copy)]
struct Label {
    handle: u32,
    text: *const u8,
}

/// Lives behind the commands in the toolbar arena, with its labels after it. The toolbar
/// forgets the source before it draws again or closes.
#[repr(C)]
pub(super) struct Receipt {
    /// RustEpubResources.cpp starts the native receipt here when the toolbar is ready.
    native: [MaybeUninit<u32>; 13],
    reader: *const EpubSession,
    commands: *const Command,
    dialog: Raw,
    selection: i16,
    label_count: u16,
}
const _: () = assert!(align_of::<Receipt>() <= align_of::<Command>());
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Receipt>() == 68 && core::mem::offset_of!(Receipt, reader) == 52);

/// Copy the finished list from the receipt into detached rows above `page`.
#[repr(C)]
struct Capture {
    receipt: *const Receipt,
    commands: *const Command,
    labels: *const Label,
    label_count: u32,
    page: *mut DetachedRows,
    out: *mut DetachedRows,
    dialog: Raw,
    selection: i32,
}

/// Bytes between the finished scene and the end of the command arena.
struct Tail {
    start: *mut u8,
    end: *mut u8,
}
impl Tail {
    fn len(&self) -> usize {
        self.end as usize - self.start as usize
    }
    unsafe fn front<T>(&mut self) -> Option<*mut T> {
        let at = self.start;
        (self.len() >= size_of::<T>()).then(|| {
            self.start = at.add(size_of::<T>());
            at.cast()
        })
    }
    /// The title and progress borrow render inputs, so keep a copy at the end.
    unsafe fn keep(&mut self, text: *const u8) -> Option<*const u8> {
        let bytes = CStr::from_ptr(text.cast()).to_bytes_with_nul();
        (self.len() >= bytes.len()).then(|| {
            self.end = self.end.sub(bytes.len());
            ptr::copy_nonoverlapping(bytes.as_ptr(), self.end, bytes.len());
            self.end.cast_const()
        })
    }
}

/// The scene that a receipt describes. `end` closes the arena behind the commands.
pub(super) struct Scene {
    pub(super) commands: *const Command,
    pub(super) count: u16,
    pub(super) end: *mut u8,
}

impl Receipt {
    /// Describe the finished scene in the tail of its own arena. A toolbar without a receipt
    /// is still shown, but nothing can replay it.
    ///
    /// # Safety
    /// The caller owns the arena. Row and pagination labels live as long as it does.
    #[inline(never)]
    pub(super) unsafe fn save(
        scene: Scene,
        label: impl Fn(u32) -> *const u8,
        reader: &EpubSession,
        dialog: Raw,
    ) -> Option<*mut Self> {
        let count = usize::from(scene.count);
        let mut tail = Tail {
            start: scene.commands.add(count).cast_mut().cast(),
            end: scene.end,
        };
        let receipt = tail.front::<Self>()?;
        if i16::try_from(scene.count).is_err() {
            return None;
        }
        let mut label_count = 0;
        for i in 0..count {
            let c = &*scene.commands.add(i);
            if c.kind != Kind::TextHandle as u8 {
                continue;
            }
            let mut text = label(c.resource);
            if text.is_null() {
                return None;
            }
            let entry = tail.front::<Label>()?;
            if matches!(
                c.resource,
                handles::TITLE | handles::PROGRESS | handles::HEADER
            ) {
                text = tail.keep(text)?;
            }
            entry.write(Label {
                handle: c.resource,
                text,
            });
            label_count += 1;
        }
        let selection = if dialog.is_null() {
            0
        } else {
            super::dialog::selection(dialog) as i16
        };
        receipt.write(Self {
            native: [MaybeUninit::uninit(); 13],
            reader,
            commands: scene.commands,
            dialog,
            selection,
            label_count,
        });
        Some(receipt)
    }

    pub(super) fn reader(&self) -> *const EpubSession {
        self.reader
    }

    #[inline(never)]
    unsafe fn capture(&self, repeat: bool) -> Option<DetachedRows> {
        let root = xp_epub_page_actions(&*self.reader, None)?;
        let mut page = DetachedRows::EMPTY;
        let reader = self.reader.cast_mut().cast::<c_void>();
        let out = ptr::from_mut(&mut page).cast();
        if !root(reader, None, ptr::null_mut(), out, repeat) {
            return None;
        }
        let mut scene = DetachedRows::EMPTY;
        let mut request = Capture {
            receipt: self,
            commands: self.commands,
            labels: ptr::from_ref(self).add(1).cast(),
            label_count: self.label_count.into(),
            page: &mut page,
            out: &mut scene,
            dialog: self.dialog,
            selection: self.selection.into(),
        };
        super::prepare(Prepare::Capture, &mut request).then_some(scene)
    }
}

/// Lend or detach the band toolbar on the panel. A pending toolbar lends its own rows.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_toolbar_list_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let receipt = &*raw.cast::<Receipt>();
    if !receipt.dialog.is_null() && open_dialog(&*receipt.reader) != receipt.dialog {
        return false;
    }
    if visit.is_some() && out.is_null() && super::pending::borrow(raw, visit, context) {
        return true;
    }
    match receipt.capture(repeat) {
        Some(rows) => deliver(rows, visit, context, out),
        None => false,
    }
}
const _: Replay = xp_toolbar_list_replay;
